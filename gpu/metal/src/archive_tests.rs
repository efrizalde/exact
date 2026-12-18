use super::*;
use std::fs;

#[test]
fn archive_retention_and_save_follow_unique_committed_descriptors() {
    use Command::*;
    let setup = exact_gpu_ring_fixture::case(1, 15, 0);
    let mut baked =
        exact_gpu_bake::rewrite_frames(&[setup], crate::target(), MetalMathMode::DefaultFast)
            .unwrap();
    let mut frame = baked.frames.pop().unwrap();
    let at = frame
        .commands
        .iter()
        .position(|c| matches!(c, CreateRenderPipeline(..)))
        .unwrap();
    let CreateRenderPipeline(_, mut desc) = frame.commands.remove(at) else {
        unreachable!()
    };
    let mut device = MetalDevice::new(Capabilities::default()).unwrap();
    device.register_shaders(baked.metal_variants).unwrap();
    device.install_binary_archive(None).unwrap();
    device.submit(SubmissionId(0), &frame);
    assert!(matches!(
        device.poll().as_slice(),
        [Reply {
            body: ReplyBody::Committed,
            ..
        }]
    ));
    let path = std::env::temp_dir().join(format!("exact-archive-reuse-{}", std::process::id()));
    let mut bytes = vec![0; 64];
    bytes.extend_from_slice(&frame.bytes);
    desc.vertex_entry.offset += 64;
    if let Some(entry) = &mut desc.fragment_entry {
        entry.offset += 64;
    }
    let mut snapshot = None;
    let start = std::time::Instant::now();
    for i in 1..=1000 {
        let handle = Handle::new(i, 1);
        let id = SubmissionId(u64::from(i));
        device.submit(
            id,
            &Frame {
                commands: vec![
                    CreateRenderPipeline(handle, desc.clone()),
                    Destroy(Kind::RenderPipeline, Handle::new(i, 1)),
                ],
                bytes: bytes.clone(),
            },
        );
        assert_eq!(
            device
                .poll()
                .into_iter()
                .map(|r| r.body)
                .collect::<Vec<_>>(),
            [ReplyBody::PipelineReady(handle), ReplyBody::Committed]
        );
        if [1, 8, 1000].contains(&i) {
            let Some(Archive::Collect(archive)) = &device.archive else {
                unreachable!()
            };
            assert_eq!(
                archive.descriptor_count(),
                1,
                "{i} creations retained duplicate descriptors"
            );
            device.save_binary_archive(&path).unwrap();
            assert_eq!(archive.export.borrow().as_ref().unwrap().descriptors, 1);
            let file = fs::metadata(&path).unwrap();
            let current = (fs::read(&path).unwrap(), file.modified().unwrap());
            if let Some(previous) = &snapshot {
                assert!(
                    &current == previous,
                    "{i} creations rewrote or grew the saved archive"
                );
            } else {
                println!("archive {} bytes", current.0.len());
                snapshot = Some(current);
            }
        }
    }
    let directory = Scratch::create(&std::env::temp_dir()).unwrap();
    let refused = device.save_binary_archive(&directory.0).unwrap_err();
    assert!(refused.contains("publish Metal archive"));
    let (bytes, _) = snapshot.unwrap();
    fs::remove_file(&path).unwrap();
    device.save_binary_archive(&path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    println!(
        "1, 8, 1000 creations; one descriptor, one write to an existing destination: {:?}",
        start.elapsed()
    );
    fs::remove_file(&path).unwrap();
    fs::remove_file(lock_of(&path)).unwrap();
}

/// The lock file publication and discard of `path` hold.
fn lock_of(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.lock", path.display()))
}

fn bake_color(changed: bool) -> exact_gpu_bake::RewrittenRecording {
    let mut frame = exact_gpu_ring_fixture::case(1, 15, 0);
    if changed {
        let needle = b"return input.color; ";
        let at = frame
            .bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap();
        frame.bytes[at..at + needle.len()].copy_from_slice(b"return -input.color;");
    }
    exact_gpu_bake::rewrite_frames(&[frame], crate::target(), MetalMathMode::DefaultFast).unwrap()
}

#[test]
fn an_archive_from_a_shorter_run_can_lack_a_registered_pipeline() {
    let a = bake_color(false);
    let b = bake_color(true);
    let folder = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = folder.0.join("partial");
    let device = || {
        let mut d = MetalDevice::new(Default::default()).unwrap();
        let mut variants = a.metal_variants.clone();
        variants.extend(b.metal_variants.clone());
        d.register_shaders(variants).unwrap();
        d
    };
    let draw = |d: &mut MetalDevice, frame: &Frame| {
        d.submit(SubmissionId(1), frame);
        d.poll()
            .into_iter()
            .map(|reply| reply.body)
            .collect::<Vec<_>>()
    };
    let committed =
        |replies: &[ReplyBody]| replies.iter().any(|r| matches!(r, ReplyBody::Committed));
    let mut first = device();
    assert!(!first.install_binary_archive(None).unwrap());
    assert!(committed(&draw(&mut first, &a.frames[0])));
    first.save_binary_archive(&path).unwrap();

    let mut strict = device();
    assert!(strict.install_binary_archive(Some(&path)).unwrap());
    assert!(matches!(
        draw(&mut strict, &b.frames[0]).as_slice(),
        [ReplyBody::Refused(_)]
    ));

    let mut game = device();
    assert!(game.install_pipeline_cache(&path).unwrap());
    assert!(
        committed(&draw(&mut game, &b.frames[0])),
        "partial cache refused a later pipeline"
    );
}

#[test]
fn stale_library_archive_is_ignored_and_rebuilt() {
    let a = bake_color(false);
    let b = bake_color(true);
    // The edited fragment entry's library changes.
    let digests = |r: &exact_gpu_bake::RewrittenRecording| {
        r.metal_variants[0]
            .libraries
            .iter()
            .map(|l| sha256(l))
            .collect::<Vec<_>>()
    };
    assert_ne!(digests(&a), digests(&b));
    let path = std::env::temp_dir().join(format!("exact-archive-stale-{}", std::process::id()));
    let start = |recording: &exact_gpu_bake::RewrittenRecording, from| {
        let mut d = MetalDevice::new(Default::default()).unwrap();
        d.register_shaders(recording.metal_variants.clone())
            .unwrap();
        d.install_binary_archive(from).unwrap();
        d
    };
    let run = |d: &mut MetalDevice, recording: &exact_gpu_bake::RewrittenRecording| {
        d.submit(SubmissionId(1), &recording.frames[0]);
        let replies = d.poll();
        assert!(
            replies
                .iter()
                .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
        );
        assert!(
            replies
                .iter()
                .any(|r| matches!(r.body, ReplyBody::Committed))
        );
    };
    let mut first = start(&a, None);
    run(&mut first, &a);
    first.save_binary_archive(&path).unwrap();
    let mut rebuilt = start(&b, Some(&path));
    assert!(
        matches!(rebuilt.archive, Some(Archive::Collect(_))),
        "stale archive was loaded"
    );
    run(&mut rebuilt, &b);
    rebuilt.save_binary_archive(&path).unwrap();
    let mut warm = start(&b, Some(&path));
    assert!(
        matches!(warm.archive, Some(Archive::Loaded(..))),
        "new archive did not load"
    );
    run(&mut warm, &b);
    fs::remove_file(&path).unwrap();
    fs::remove_file(lock_of(&path)).unwrap();
}

#[test]
fn stale_archive_key_dimensions_and_payload_are_refused() {
    let make_key = |build: &[u8], gpu: &str, family, digest| {
        key_for(build, gpu, family, std::iter::once(digest))
    };
    let key = make_key(b"build-0", "gpu-0", 1, [1; 32]);
    let native = b"native bytes";
    let mut bytes = envelope(key, native.to_vec());
    assert_eq!(payload(&bytes, key), Some(native.as_slice()));
    for other in [
        make_key(b"build-1", "gpu-0", 1, [1; 32]),
        make_key(b"build-0", "gpu-1", 1, [1; 32]),
        make_key(b"build-0", "gpu-0", 2, [1; 32]),
        make_key(b"build-0", "gpu-0", 1, [2; 32]),
    ] {
        assert_eq!(payload(&bytes, other), None);
    }
    *bytes.last_mut().unwrap() ^= 1;
    assert_eq!(payload(&bytes, key), None);
}

#[test]
fn seeded_cached_archive_open_exception_is_a_miss() {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    let recording = exact_gpu_bake::rewrite_frames(
        &[exact_gpu_ring_fixture::case(1, 15, 0)],
        crate::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let mut d = MetalDevice::new(Default::default()).unwrap();
    d.register_shaders(recording.metal_variants).unwrap();
    let key = d.archive_key().unwrap();
    fs::write(&path, envelope(key, b"cached archive".to_vec())).unwrap();
    let mut attempted = false;
    let loaded = d
        .install_archive(Some(&path), MTLPipelineOption::empty(), |_, staged| {
            assert_eq!(fs::read(staged.unwrap()).unwrap(), b"cached archive");
            attempted = true;
            objc2_quartz_core::CAMetalLayer::new().setMaximumDrawableCount(1);
            unreachable!("invalid drawable count must throw");
        })
        .unwrap();
    assert!(attempted && !loaded);
    d.submit(SubmissionId(1), &recording.frames[0]);
    assert!(
        d.poll()
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
    );
    d.save_binary_archive(&path).unwrap();
    assert!(d.install_binary_archive(Some(&path)).unwrap());
}

#[test]
fn seeded_mixed_archive_envelope_is_refused() {
    let current = [5; 32];
    let mut other = envelope([6; 32], b"other archive".to_vec());
    assert_eq!(payload(&other, [6; 32]), Some(b"other archive".as_slice()));
    other[MAGIC.len()..MAGIC.len() + current.len()].copy_from_slice(&current);
    assert!(payload(&other, current).is_none());
}

#[test]
fn replaced_variant_drops_its_collecting_descriptors_and_cached_export() {
    let setup = exact_gpu_ring_fixture::case(1, 15, 0);
    let mut other = setup.clone();
    let authored = b"return input.color; ";
    let mut replacements = other
        .bytes
        .windows(authored.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == authored);
    let offset = replacements.next().unwrap().0;
    assert!(replacements.next().is_none());
    other.bytes[offset..offset + authored.len()].copy_from_slice(b"return -input.color;");
    let bake = |frame| {
        exact_gpu_bake::rewrite_frames(&[frame], crate::target(), MetalMathMode::DefaultFast)
            .unwrap()
    };
    let mut first = bake(setup);
    let original = first.metal_variants.pop().unwrap();
    let changed = bake(other).metal_variants.pop().unwrap();
    assert_ne!(changed.libraries, original.libraries);
    let replacement = BakedMetalVariant::new(
        changed.vertex_layouts,
        changed.abi,
        original.reflection.clone(),
        changed.stages,
        changed.libraries,
    );
    assert_eq!(
        (replacement.key, replacement.vertex_layouts_hash),
        (original.key, original.vertex_layouts_hash)
    );
    assert_ne!(replacement.manifest_sha256, original.manifest_sha256);

    let mut d = MetalDevice::new(Default::default()).unwrap();
    d.register_shaders(vec![original]).unwrap();
    assert!(!d.install_binary_archive(None).unwrap());
    let frame = &first.frames[0];
    d.submit(SubmissionId(1), frame);
    assert!(
        d.poll()
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
    );
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    d.save_binary_archive(&path).unwrap();

    d.register_shaders(vec![replacement.clone()]).unwrap();
    let Some(Archive::Collect(archive)) = &d.archive else {
        panic!("collector not installed")
    };
    assert!(
        archive.descriptors.is_empty(),
        "old variant's descriptor survived replacement"
    );
    assert!(
        archive.export.borrow().is_none(),
        "expired export survived replacement"
    );

    let mut new_pipeline = frame
        .commands
        .iter()
        .find(|c| matches!(c, Command::CreateRenderPipeline(..)))
        .unwrap()
        .clone();
    let Command::CreateRenderPipeline(handle, _) = &mut new_pipeline else {
        unreachable!()
    };
    *handle = Handle::new(1, 1);
    d.submit(
        SubmissionId(2),
        &Frame {
            commands: vec![new_pipeline],
            bytes: frame.bytes.clone(),
        },
    );
    assert!(
        d.poll()
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
    );
    d.save_binary_archive(&path).unwrap();
    let mut warm = MetalDevice::new(Default::default()).unwrap();
    warm.register_shaders(vec![replacement]).unwrap();
    assert!(warm.install_binary_archive(Some(&path)).unwrap());
    warm.submit(SubmissionId(1), frame);
    assert!(
        warm.poll()
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
    );
}

/// Metal's refusal to serialize an archive restored from a file whose staged payload is gone:
/// the error it gives, Cocoa's 4.
fn refuse_serialize(
    _: &ProtocolObject<dyn MTLBinaryArchive>,
    _: &objc2_foundation::NSURL,
) -> Result<(), Retained<NSError>> {
    Err(ffi::foundation_error(false, 4))
}

/// Deletes the staged payload `d`'s loaded archive was opened from, which Metal reads again to
/// serialize it.
fn lose_payload(d: &MetalDevice) {
    let Some(Archive::Loaded(_, restored, _)) = &d.archive else {
        unreachable!("a loaded archive")
    };
    // Serializing the archive may have consumed it already. The stage directory stays: its
    // name is free for another stage only once the archive drops it.
    match fs::remove_file(restored.borrow().backing.0.join("payload")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        removed => removed.unwrap(),
    }
}

/// Saves `d`'s loaded archive to `path` after its staged payload is gone, as Metal refuses it.
fn save_refused(d: &MetalDevice, path: &Path) -> Result<(), String> {
    lose_payload(d);
    d.save_archive(path, &refuse_serialize)
}

fn ring_recording() -> exact_gpu_bake::RewrittenRecording {
    exact_gpu_bake::rewrite_frames(
        &[exact_gpu_ring_fixture::case(1, 15, 0)],
        crate::target(),
        MetalMathMode::DefaultFast,
    )
    .unwrap()
}

/// A device that ran the ring's frame with the archive at `from`, and whether it loaded one.
fn launch(
    recording: &exact_gpu_bake::RewrittenRecording,
    from: Option<&Path>,
) -> (MetalDevice, bool) {
    let mut d = MetalDevice::new(Default::default()).unwrap();
    d.register_shaders(recording.metal_variants.clone())
        .unwrap();
    let loaded = d.install_binary_archive(from).unwrap();
    d.submit(SubmissionId(1), &recording.frames[0]);
    assert!(
        d.poll()
            .iter()
            .any(|r| matches!(r.body, ReplyBody::PipelineReady(_)))
    );
    (d, loaded)
}

/// A device that loaded the archive a first launch saved at `path`.
fn warm(recording: &exact_gpu_bake::RewrittenRecording, path: &Path) -> MetalDevice {
    let (first, loaded) = launch(recording, None);
    assert!(!loaded);
    first.save_binary_archive(path).unwrap();
    let (warm, loaded) = launch(recording, Some(path));
    assert!(loaded, "the saved archive did not load");
    warm
}

/// Saves a loaded archive to `path` with `serialize`, as the old behaviour did: any refusal
/// unlinks `path`. The seeds below run it through the same checks.
fn save_unlinking_destination(
    d: &MetalDevice,
    path: &Path,
    serialize: Serialize,
) -> Result<(), String> {
    let Some(Archive::Loaded(raw, ..)) = &d.archive else {
        unreachable!("a loaded archive")
    };
    match save(raw, d.archive_key()?, path, serialize) {
        Ok(_) => Ok(()),
        Err(_) => {
            let _ = fs::remove_file(path);
            Ok(())
        }
    }
}

/// A loaded archive that Metal will not serialize leaves no file behind: the
/// next launch collects afresh, saves, and the launch after it loads that.
fn unserializable_loaded_archive_goes(
    save_loaded: impl Fn(&MetalDevice, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    let recording = ring_recording();
    let warm = warm(&recording, &path);
    save_loaded(&warm, &path).map_err(|e| format!("save refused: {e}"))?;
    if path.exists() {
        return Err("the unserializable archive's file was kept".into());
    }
    let (fresh, loaded) = launch(&recording, Some(&path));
    if loaded {
        return Err("the next launch loaded an archive".into());
    }
    fresh.save_binary_archive(&path).unwrap();
    assert!(
        launch(&recording, Some(&path)).1,
        "the fresh archive did not load"
    );
    Ok(())
}

#[test]
fn an_unserializable_loaded_archive_is_discarded_not_frozen() {
    unserializable_loaded_archive_goes(save_refused).unwrap();
}

#[test]
fn seeded_unserializable_loaded_archive_kept_frozen_is_refused() {
    // The behaviour before: the refusal is returned and the file stays.
    let refusal = unserializable_loaded_archive_goes(|d, path| {
        let Some(Archive::Loaded(raw, ..)) = &d.archive else {
            unreachable!("a loaded archive")
        };
        save(raw, d.archive_key()?, path, &refuse_serialize)
            .map(drop)
            .map_err(Unsaved::text)
    })
    .unwrap_err();
    assert!(
        refusal.starts_with("save refused: serialize Metal archive"),
        "{refusal}"
    );
}

/// Metal itself: a loaded archive serializes from its kept payload, to a new path the next
/// launch loads; once that payload is gone, a refusal removes only the file it was read from.
#[test]
fn a_loaded_archive_serializes_from_its_payload_and_is_refused_without_it() {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let (path, copy) = (scratch.0.join("archive"), scratch.0.join("copy"));
    let recording = ring_recording();
    let warm = warm(&recording, &path);
    warm.save_binary_archive(&copy).unwrap();
    assert!(
        launch(&recording, Some(&copy)).1,
        "the loaded archive's copy did not load"
    );
    lose_payload(&warm);
    // Metal may still hold the payload it read; either it serializes the archive, or it
    // refuses and the file read goes. Nothing else is touched, and the save succeeds.
    let other = scratch.0.join("other");
    warm.save_binary_archive(&other).unwrap();
    assert_eq!(
        other.exists(),
        path.exists(),
        "a refused archive was published, or a published one lost the file it was read from"
    );
    assert!(copy.exists(), "a file the archive was not read from went");
}

/// A refused save to another path leaves that path, and removes the file read.
fn refused_save_elsewhere(
    save_loaded: impl Fn(&MetalDevice, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let (path, other) = (scratch.0.join("archive"), scratch.0.join("other"));
    let warm = warm(&ring_recording(), &path);
    fs::copy(&path, &other).unwrap();
    let before = fs::read(&other).unwrap();
    save_loaded(&warm, &other)?;
    if fs::read(&other).ok() != Some(before) {
        return Err("a refused save removed an archive it was not read from".into());
    }
    if path.exists() {
        return Err("a refused save kept the file the archive was read from".into());
    }
    Ok(())
}

#[test]
fn a_refused_save_elsewhere_keeps_that_file_and_removes_the_one_read() {
    refused_save_elsewhere(save_refused).unwrap();
}

#[test]
fn seeded_refused_save_unlinking_its_destination_is_refused() {
    let refusal =
        refused_save_elsewhere(|d, path| save_unlinking_destination(d, path, &refuse_serialize))
            .unwrap_err();
    assert!(
        refusal.contains("removed an archive it was not read from"),
        "{refusal}"
    );
}

/// A file that replaced the one read survives a refused save.
fn refused_save_after_replacement(
    discard: impl Fn(&MetalDevice, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    let warm = warm(&ring_recording(), &path);
    let replacement = scratch.0.join("replacement");
    fs::write(&replacement, b"a newer archive").unwrap();
    fs::rename(&replacement, &path).unwrap();
    discard(&warm, &path)?;
    match fs::read(&path) {
        Ok(bytes) if bytes == b"a newer archive" => Ok(()),
        _ => Err("a refused save removed a file that replaced the one read".into()),
    }
}

#[test]
fn a_refused_save_keeps_a_file_that_replaced_the_one_read() {
    refused_save_after_replacement(save_refused).unwrap();
}

#[test]
fn seeded_refused_save_unlinking_without_identity_is_refused() {
    let refusal = refused_save_after_replacement(|d, path| {
        save_unlinking_destination(d, path, &refuse_serialize)
    })
    .unwrap_err();
    assert!(
        refusal.contains("removed a file that replaced the one read"),
        "{refusal}"
    );
}

/// A stage that takes no file, as Metal reports it, and a destination with no directory both
/// fail the save, and the file read stays.
fn unwritable_save_fails(
    save_loaded: impl Fn(&MetalDevice, &Path, Serialize) -> Result<(), String>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    let warm = warm(&ring_recording(), &path);
    // Metal's own error for a stage made read-only before it writes; the empty stage is
    // still removed, as its parent is writable.
    let read_only = |raw: &ProtocolObject<dyn MTLBinaryArchive>, url: &objc2_foundation::NSURL| {
        let stage = url.to_file_path().unwrap().parent().unwrap().to_path_buf();
        fs::set_permissions(&stage, std::os::unix::fs::PermissionsExt::from_mode(0o555)).unwrap();
        serialize(raw, url)
    };
    match save_loaded(&warm, &path, &read_only) {
        Err(e) if e.contains("stage Metal archive") => {}
        other => return Err(format!("a read-only stage was answered {other:?}")),
    }
    let missing = scratch.0.join("missing/archive");
    match save_loaded(&warm, &missing, &serialize) {
        Err(e) if e.starts_with("stage Metal archive") => {}
        other => {
            return Err(format!(
                "a destination with no directory was answered {other:?}"
            ));
        }
    }
    if !path.exists() {
        return Err("a failed save removed the file read".into());
    }
    Ok(())
}

#[test]
fn a_stage_that_takes_no_file_fails_the_save() {
    unwritable_save_fails(|d, path, serialize| d.save_archive(path, serialize)).unwrap();
}

#[test]
fn seeded_every_serializer_error_counted_a_refusal_is_refused() {
    // The behaviour before: any serializer error discarded the archive and answered Ok.
    let refusal = unwritable_save_fails(|d, path, serialize| {
        let Some(Archive::Loaded(raw, restored, _)) = &d.archive else {
            unreachable!("a loaded archive")
        };
        let refused = std::cell::Cell::new(false);
        let watched = |raw: &_, url: &_| serialize(raw, url).inspect_err(|_| refused.set(true));
        match save(raw, d.archive_key()?, path, &watched) {
            Err(_) if refused.get() => {
                let restored = restored.borrow();
                restored.origin.as_ref().map_or(Ok(()), Origin::discard)
            }
            other => other.map(drop).map_err(Unsaved::text),
        }
    })
    .unwrap_err();
    assert!(
        refusal.starts_with("a read-only stage was answered Ok"),
        "{refusal}"
    );
}

/// Errors that may be a failed write fail the save and keep the file read, and the archive
/// still discards it on a refusal after them: an error Metal gives a refusal while the staged
/// payload is kept (as a nearly full disk can, though a small file still fits), and errors
/// Foundation names a failed write after the payload is gone.
fn ambiguous_errors_keep_the_file_read(
    save_loaded: impl Fn(&MetalDevice, &Path, Serialize) -> Result<(), String>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let path = scratch.0.join("archive");
    let warm = warm(&ring_recording(), &path);
    let no_space = |_: &ProtocolObject<dyn MTLBinaryArchive>, _: &objc2_foundation::NSURL| {
        Err(ffi::foundation_error(true, 28))
    };
    let out_of_space = |_: &ProtocolObject<dyn MTLBinaryArchive>, _: &objc2_foundation::NSURL| {
        Err(ffi::foundation_error(false, 640))
    };
    let wrapped_no_space = |_: &ProtocolObject<dyn MTLBinaryArchive>,
                            _: &objc2_foundation::NSURL| {
        let inner = ffi::foundation_error(true, 28);
        Err(ffi::foundation_error_with_underlying(false, 4, &inner))
    };
    let deep_no_space = |_: &ProtocolObject<dyn MTLBinaryArchive>, _: &objc2_foundation::NSURL| {
        let mut err = ffi::foundation_error(true, 28);
        for _ in 0..9 {
            err = ffi::foundation_error_with_underlying(false, 4, &err);
        }
        Err(err)
    };
    let unrecognized = |_: &ProtocolObject<dyn MTLBinaryArchive>, _: &objc2_foundation::NSURL| {
        Err(ffi::foundation_error(false, 999))
    };
    let cases: [(&str, Serialize); 6] = [
        ("a refusal's error with the payload kept", &refuse_serialize),
        ("POSIX ENOSPC with the payload gone", &no_space),
        (
            "Cocoa's out-of-space error with the payload gone",
            &out_of_space,
        ),
        (
            "Cocoa 4 wrapping POSIX ENOSPC with the payload gone",
            &wrapped_no_space,
        ),
        (
            "Cocoa 4 wrapping POSIX ENOSPC at depth 9 with the payload gone",
            &deep_no_space,
        ),
        (
            "an unrecognized Cocoa error with the payload gone",
            &unrecognized,
        ),
    ];
    for (i, (what, serialize)) in cases.into_iter().enumerate() {
        if i == 1 {
            lose_payload(&warm);
        }
        match save_loaded(&warm, &path, serialize) {
            Err(e) if e.starts_with("serialize Metal archive") => {}
            other => return Err(format!("{what} was answered {other:?}")),
        }
        if !path.exists() {
            return Err(format!("{what} removed the file read"));
        }
    }
    save_loaded(&warm, &path, &refuse_serialize)?;
    if path.exists() {
        return Err("a refusal after failed saves kept the file read".into());
    }
    Ok(())
}

#[test]
fn an_error_that_may_be_a_failed_write_fails_the_save_and_keeps_the_file_read() {
    ambiguous_errors_keep_the_file_read(|d, path, serialize| d.save_archive(path, serialize))
        .unwrap();
}

#[test]
fn seeded_refusal_judged_by_a_probe_write_alone_is_refused() {
    // The behaviour before: a serializer error from a stage that takes a small file discarded
    // the file read and answered Ok, whether or not the payload was gone.
    let refusal = ambiguous_errors_keep_the_file_read(|d, path, serialize| {
        let Some(Archive::Loaded(raw, restored, _)) = &d.archive else {
            unreachable!("a loaded archive")
        };
        match save(raw, d.archive_key()?, path, serialize) {
            Err(Unsaved::Refused(_)) => {
                let restored = restored.borrow();
                restored.origin.as_ref().map_or(Ok(()), Origin::discard)
            }
            other => other.map(drop).map_err(Unsaved::text),
        }
    })
    .unwrap_err();
    assert!(
        refusal.starts_with("a refusal's error with the payload kept was answered Ok"),
        "{refusal}"
    );
}

#[test]
fn seeded_refusal_blind_to_write_errors_is_refused() {
    // A classifier that reads no error domain: every serializer error reaches it as a refusal's.
    let refusal = ambiguous_errors_keep_the_file_read(|d, path, serialize| {
        let blind = |raw: &ProtocolObject<dyn MTLBinaryArchive>, url: &objc2_foundation::NSURL| {
            serialize(raw, url).or_else(|_| refuse_serialize(raw, url))
        };
        d.save_archive(path, &blind)
    })
    .unwrap_err();
    assert!(
        refusal.starts_with("POSIX ENOSPC with the payload gone was answered Ok"),
        "{refusal}"
    );
}

/// Another session publishes at the path a discard checked, between its check and its
/// removal: the published archive stays.
fn publication_during_discard_survives(
    discard: impl Fn(&Origin, &dyn Fn()) -> Result<(), String>,
    publish: fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let scratch = Scratch::create(&std::env::temp_dir()).unwrap();
    let (path, newer) = (scratch.0.join("archive"), scratch.0.join("newer"));
    fs::write(&path, b"the archive read").unwrap();
    fs::write(&newer, b"a newer archive").unwrap();
    let read = fs::metadata(&path).unwrap();
    let origin = Origin {
        path: path.clone(),
        dev: read.dev(),
        ino: read.ino(),
    };
    let publisher = std::cell::Cell::new(None);
    let between = || {
        let (newer, path) = (newer.clone(), path.clone());
        let (done, finished) = std::sync::mpsc::channel();
        publisher.set(Some(std::thread::spawn(move || {
            let published = publish(&newer, &path);
            let _ = done.send(());
            published
        })));
        // The publication runs to its end here unless the discard holds it off.
        let _ = finished.recv_timeout(std::time::Duration::from_millis(1000));
    };
    discard(&origin, &between)?;
    let publisher = publisher
        .take()
        .ok_or("the discard never reached its removal")?;
    publisher
        .join()
        .unwrap()
        .map_err(|e| format!("publish: {e}"))?;
    match fs::read(&path) {
        Ok(bytes) if bytes == b"a newer archive" => Ok(()),
        _ => Err("a discard removed an archive published after its check".into()),
    }
}

fn publish_locked(staged: &Path, path: &Path) -> std::io::Result<()> {
    publish(staged, path).map(drop)
}

#[test]
fn a_discard_and_a_publication_at_one_path_never_interleave() {
    publication_during_discard_survives(|o, between| o.discard_after(between), publish_locked)
        .unwrap();
}

#[test]
fn seeded_discard_without_the_lock_is_refused() {
    // The behaviour before: the check and the removal held nothing.
    let refusal = publication_during_discard_survives(
        |o, between| {
            let current = fs::metadata(&o.path).map_err(|e| e.to_string())?;
            if (current.dev(), current.ino()) == (o.dev, o.ino) {
                between();
                fs::remove_file(&o.path).map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        publish_locked,
    )
    .unwrap_err();
    assert!(
        refusal.contains("removed an archive published after"),
        "{refusal}"
    );
}

#[test]
fn seeded_publication_without_the_lock_is_refused() {
    let refusal = publication_during_discard_survives(
        |o, between| o.discard_after(between),
        |staged, path| fs::rename(staged, path),
    )
    .unwrap_err();
    assert!(
        refusal.contains("removed an archive published after"),
        "{refusal}"
    );
}
