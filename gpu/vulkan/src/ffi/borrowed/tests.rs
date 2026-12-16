use super::*;
use crate::presentation_mode::Plain;
use exact_gpu_device::*;

fn source() -> Frame {
    let h = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: Size {
                        width: 1,
                        height: 1,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::WriteTexture(
                h,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                ByteRange {
                    offset: 0,
                    length: 4,
                },
                4,
                0,
            ),
            Command::Present {
                target: PresentTarget::SharedTexture(h),
            },
        ],
        bytes: vec![255, 128, 0, 255],
    }
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn presents_into_borrowed_srgb_and_retires_views() {
    let device = if std::env::var_os("EXACT_VULKAN_VALIDATION").is_some() {
        VulkanDevice::with_validation(Capabilities::default())
    } else {
        VulkanDevice::new(Capabilities::default())
    }
    .unwrap();
    check_pixels_and_retirement(device);
}

#[cfg(feature = "runtime-creation")]
#[test]
#[ignore = "requires a Vulkan driver"]
fn presents_on_the_runtime_selected_queue_with_fences() {
    check_pixels_and_retirement(crate::ffi::provider::tests::device_with_fences());
}

fn check_pixels_and_retirement(mut device: VulkanDevice) {
    let binding = device.binding().unwrap();
    let cx = device.cx.clone();
    assert_eq!(binding.device, cx.raw.handle());
    assert_eq!(binding.physical_device, cx.physical);
    assert_eq!(binding.queue_family_index, cx.family);
    assert_eq!(binding.queue_index, 0);
    let format = vk::Format::R8G8B8A8_SRGB;
    let size = Size {
        width: 2,
        height: 2,
    };
    let extent = vk::Extent3D {
        width: 2,
        height: 2,
        depth: 1,
    };
    let image = cx
        .image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(extent)
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC),
        )
        .unwrap();
    let mut invalid = source();
    invalid.commands.pop();
    // SAFETY: This standalone attachment is live and exclusive until drained.
    let submit = |device: &mut VulkanDevice, frame: &Frame| unsafe {
        device.submit_to_image(SubmissionId(1), frame, image.raw(), format, size)
    };
    assert!(
        submit(&mut device, &invalid)
            .unwrap_err()
            .contains("exactly one")
    );
    assert_eq!(device.serial, 0);
    submit(&mut device, &source()).unwrap();
    assert_eq!(device.flight.len(), 1);
    assert!(device.flight[0]._present_held[0].destination.is_some());
    device.drain_images().unwrap();
    assert!(device.flight.is_empty());

    // The backend has retired its view. The original image still belongs to us.
    let output = cx
        .buffer(
            16,
            vk::BufferUsageFlags::TRANSFER_DST,
            crate::ffi::MemoryLocation::CpuToGpu,
        )
        .unwrap();
    let encoder = cx.begin::<Plain>(&device.command_pools).unwrap();
    let cmd = &encoder.commands;
    let color = vk::ImageAspectFlags::COLOR;
    cmd.barrier(
        &[],
        &[vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image.raw())
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(color)
                    .layer_count(1)
                    .level_count(1),
            )],
    );
    cmd.read_image(
        image.raw(),
        &output,
        vk::BufferImageCopy::default()
            .image_extent(extent)
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(color)
                    .layer_count(1),
            ),
    );
    cmd.barrier(
        &[vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(output.raw())
            .size(16)],
        &[],
    );
    cx.end(cmd).unwrap();
    let serial = device.serial + 1;
    assert!(cx.submit(cmd, serial, &Default::default()).is_ok());
    cx.wait(serial).unwrap();
    for pixel in output.read(0, 16).as_chunks::<4>().0 {
        assert!(
            matches!(pixel, [255, 187..=189, 0, 255]),
            "sRGB pixel {pixel:?}"
        );
    }
    drop((encoder, output, image, cx));
    let messages = device.close_with_validation_messages().unwrap();
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn borrowed_submission_requires_one_shared_presentation() {
    let mut frame = source();
    assert!(check_presentation(&frame).is_ok());
    let shared = frame.commands.pop().unwrap();
    assert!(check_presentation(&frame).is_err());
    frame.commands.push(Command::Present {
        target: PresentTarget::Surface {
            surface: SurfaceId(1),
            texture: Handle::new(0, 1),
        },
    });
    assert!(check_presentation(&frame).is_err());
    frame.commands.push(shared);
    assert!(check_presentation(&frame).is_err());
}
