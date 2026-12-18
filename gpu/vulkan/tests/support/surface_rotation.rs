//! `LLP 1187.001 B3/V5` asymmetric four-quadrant rotation and `LLP 1226.002 D1` scaled
//! presentation pixel verification under headless Lavapipe + Khronos synchronization validation.
use super::*;
use ffi::Point;
use surface_boundary::{Boundary, Profile};
use vk::SurfaceTransformFlagsKHR as Turn;

const ID: SurfaceId = SurfaceId(0);
const RGBA: Format = Format::Rgba8Unorm;
const NATURAL: Size = Size {
    width: 8,
    height: 4,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];

fn boundary<T, M: Mode>(d: &GraphicsQueue<M>, read: impl FnOnce(&mut Boundary) -> T) -> T {
    read(d.cx.trace.borrow_mut().boundary.as_mut().unwrap())
}

fn received<M: Mode>(d: &GraphicsQueue<M>, point: Point, result: vk::Result) -> usize {
    boundary(d, |b| {
        b.received
            .iter()
            .filter(|(p, r)| *p == point && *r == result)
            .count()
    })
}

fn extent(size: Size) -> vk::Extent2D {
    vk::Extent2D {
        width: size.width,
        height: size.height,
    }
}

fn android_device(natural: Size) -> PacedVulkanDevice {
    let d = open_as(true, false);
    boundary(&d, |b| {
        b.profile = Profile::Android;
        b.current_extent = Some(extent(natural));
    });
    d.cx.trace.borrow_mut().read_surface = true;
    d
}

/// Builds a 4-quadrant upright RGBA8 image (`TL=RED, TR=GREEN, BL=BLUE, BR=YELLOW`).
fn quadrants(size: Size) -> Vec<u8> {
    let mut out = Vec::with_capacity(size.width as usize * size.height as usize * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            let color = match (x < size.width / 2, y < size.height / 2) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                (false, false) => YELLOW,
            };
            out.extend_from_slice(&color);
        }
    }
    out
}

/// Exact swapchain buffer bytes expected after pre-rotating `src` (`logical`) by `turn`
/// clockwise into the natural orientation declared by `preTransform` (`V5`).
fn expected_swapchain_bytes(src: &[u8], logical: Size, turn: Turn) -> (Size, Vec<u8>) {
    let ws = logical.width as usize;
    let hs = logical.height as usize;
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * ws + x) * 4;
        [src[i], src[i + 1], src[i + 2], src[i + 3]]
    };
    let (wb, hb) = if turn == Turn::ROTATE_90 || turn == Turn::ROTATE_270 {
        (hs, ws)
    } else {
        (ws, hs)
    };
    let mut out = Vec::with_capacity(wb * hb * 4);
    for by in 0..hb {
        for bx in 0..wb {
            let color = match turn {
                Turn::IDENTITY | Turn::INHERIT => px(bx, by),
                // Invert the source-to-buffer turn to find each pixel's source.
                Turn::ROTATE_90 => px(by, hs - 1 - bx),
                Turn::ROTATE_180 => px(ws - 1 - bx, hs - 1 - by),
                Turn::ROTATE_270 => px(ws - 1 - by, bx),
                other => panic!("unexpected turn {other:?}"),
            };
            out.extend_from_slice(&color);
        }
    }
    (
        Size {
            width: wb as u32,
            height: hb as u32,
        },
        out,
    )
}

/// Uploads `bytes` into a fresh `src_size` RGBA8 texture (`handle_index`) and presents to `ID`.
fn upload_and_present(
    d: &mut PacedVulkanDevice,
    sub_id: u64,
    handle_index: u32,
    src_size: Size,
    bytes: &[u8],
) -> Vec<Reply> {
    let h = Handle::new(handle_index, d.generation());
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: src_size,
                    samples: SampleCount::One,
                    usage: TextureUsage::COPY_DST
                        | TextureUsage::COPY_SRC
                        | TextureUsage::RENDER_ATTACHMENT,
                    format: RGBA,
                    layers: 0,
                },
            ),
            Command::WriteTexture(
                h,
                Rect {
                    x: 0,
                    y: 0,
                    width: src_size.width,
                    height: src_size.height,
                },
                ByteRange {
                    offset: 0,
                    length: bytes.len() as u32,
                },
                src_size.width * 4,
                0,
            ),
            Command::Present {
                target: PresentTarget::Surface {
                    surface: ID,
                    texture: h,
                },
            },
            Command::Destroy(Kind::Texture, Handle::new(h.index, h.generation)),
        ],
        bytes: bytes.to_vec(),
    };
    d.submit(SubmissionId(sub_id), &frame);
    output(d)
}

fn surface_readback(replies: &[Reply], sub_id: u64) -> (Size, Vec<u8>) {
    committed(replies, sub_id);
    replies
        .iter()
        .find_map(|r| match &r.body {
            ReplyBody::Readback {
                id,
                width,
                height,
                bytes,
                ..
            } if r.submission.0 == sub_id && *id == u64::MAX => Some((
                Size {
                    width: *width,
                    height: *height,
                },
                bytes.clone(),
            )),
            _ => None,
        })
        .expect("surface swapchain readback")
}

fn verify_rotation_at(
    d: &mut PacedVulkanDevice,
    sub_id: u64,
    logical: Size,
    turn: Turn,
    expect_turn: Turn,
) {
    let src = quadrants(logical);
    let replies = upload_and_present(d, sub_id, sub_id as u32, logical, &src);
    let (actual_size, actual_bytes) = surface_readback(&replies, sub_id);
    let (expected_size, expected_bytes) = expected_swapchain_bytes(&src, logical, expect_turn);
    assert_eq!(
        actual_size, expected_size,
        "swapchain buffer extent mismatch for {turn:?}"
    );
    assert_eq!(
        actual_bytes, expected_bytes,
        "V5 asymmetric 4-quadrant pixel mismatch for {turn:?} (expected {expect_turn:?})"
    );
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn v5_asymmetric_quadrant_pre_rotation_pixels_match_at_every_turn() {
    let mut d = android_device(NATURAL);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, NATURAL, RGBA, ()).unwrap();

    // 1. Upright 1:1 uses the zero-draw `copy_image` fast path.
    verify_rotation_at(&mut d, 1, NATURAL, Turn::IDENTITY, Turn::IDENTITY);
    assert!(
        d.present_drawer.is_none(),
        "upright 1:1 present must stay on copy_image without creating PresentDrawer"
    );
    assert_eq!(
        boundary(&d, |b| b.made.last().unwrap().pre_transform),
        Turn::IDENTITY
    );

    // 2. Live 180° turn with NO resize event: suboptimal once, rebuilds at ROTATE_180, then 0 suboptimal.
    boundary(&d, |b| b.turn(Turn::ROTATE_180, extent(NATURAL)));
    let src = quadrants(NATURAL);
    let r = upload_and_present(&mut d, 2, 2, NATURAL, &src);
    committed(&r, 2);
    assert_eq!(received(&d, Point::Present, vk::Result::SUBOPTIMAL_KHR), 1);
    verify_rotation_at(&mut d, 3, NATURAL, Turn::ROTATE_180, Turn::ROTATE_180);
    assert_eq!(
        boundary(&d, |b| b.made.last().unwrap().pre_transform),
        Turn::ROTATE_180
    );
    assert_eq!(
        received(&d, Point::Present, vk::Result::SUBOPTIMAL_KHR),
        1,
        "ROTATE_180 chain must present with zero additional SUBOPTIMAL_KHR"
    );

    // 3. Live 90° quarter turn: user sees 4x8, chain buffer swaps to 8x4 with preTransform = ROTATE_90.
    let quarter = Size {
        width: NATURAL.height,
        height: NATURAL.width,
    };
    boundary(&d, |b| b.turn(Turn::ROTATE_90, extent(NATURAL)));
    d.resize_window(ID, quarter).unwrap();
    verify_rotation_at(&mut d, 4, quarter, Turn::ROTATE_90, Turn::ROTATE_90);
    assert_eq!(
        boundary(&d, |b| b.made.last().unwrap().pre_transform),
        Turn::ROTATE_90
    );
    verify_rotation_at(&mut d, 5, quarter, Turn::ROTATE_90, Turn::ROTATE_90);
    assert_eq!(
        received(&d, Point::Present, vk::Result::SUBOPTIMAL_KHR),
        1,
        "ROTATE_90 chain must present with zero additional SUBOPTIMAL_KHR"
    );

    // 4. Live 270° quarter turn (same 4x8 logical extent, NO resize): suboptimal once, rebuilds at ROTATE_270.
    boundary(&d, |b| b.turn(Turn::ROTATE_270, extent(NATURAL)));
    let src_q = quadrants(quarter);
    let r = upload_and_present(&mut d, 6, 6, quarter, &src_q);
    committed(&r, 6);
    assert_eq!(received(&d, Point::Present, vk::Result::SUBOPTIMAL_KHR), 2);
    verify_rotation_at(&mut d, 7, quarter, Turn::ROTATE_270, Turn::ROTATE_270);
    assert_eq!(
        boundary(&d, |b| b.made.last().unwrap().pre_transform),
        Turn::ROTATE_270
    );
    assert_eq!(received(&d, Point::Present, vk::Result::SUBOPTIMAL_KHR), 2);

    // 5. Return to IDENTITY (8x4) and verify clean teardown with zero handle leaks.
    boundary(&d, |b| b.turn(Turn::IDENTITY, extent(NATURAL)));
    d.resize_window(ID, NATURAL).unwrap();
    verify_rotation_at(&mut d, 8, NATURAL, Turn::IDENTITY, Turn::IDENTITY);
    d.detach_surface(ID).unwrap();
    clean(d);
}

/// W1 seeded fault: comparing ROTATE_90 swapchain pixels against ROTATE_270 expectations must fail.
#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "V5 asymmetric 4-quadrant pixel mismatch")]
fn seeded_v5_wrong_rotation_angle_fails_quadrant_check() {
    let mut d = android_device(NATURAL);
    let quarter = Size {
        width: NATURAL.height,
        height: NATURAL.width,
    };
    boundary(&d, |b| b.turn(Turn::ROTATE_90, extent(NATURAL)));
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, quarter, RGBA, ()).unwrap();
    verify_rotation_at(&mut d, 1, quarter, Turn::ROTATE_90, Turn::ROTATE_270);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn scaled_present_upsamples_into_surface_and_refuses_oversized() {
    let full = Size {
        width: 16,
        height: 8,
    };
    let scaled = Size {
        width: 12,
        height: 6,
    };
    let mut d = android_device(full);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, full, RGBA, ()).unwrap();

    // 1. 0.75x upright scaled present upsamples cleanly to 16x8 with intact quadrant corners.
    let src = quadrants(scaled);
    let r = upload_and_present(&mut d, 1, 1, scaled, &src);
    let (actual_size, bytes) = surface_readback(&r, 1);
    assert_eq!(actual_size, full);
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * full.width as usize + x) * 4;
        [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
    };
    assert_eq!(px(0, 0), RED, "top-left corner");
    assert_eq!(px(15, 0), GREEN, "top-right corner");
    assert_eq!(px(0, 7), BLUE, "bottom-left corner");
    assert_eq!(px(15, 7), YELLOW, "bottom-right corner");

    // 2. Oversized present (20x8 > 16x8) is refused by preflight.
    let too_big = Size {
        width: 20,
        height: 8,
    };
    let h = Handle::new(2, d.generation());
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: too_big,
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    format: RGBA,
                    layers: 0,
                },
            ),
            Command::Present {
                target: PresentTarget::Surface {
                    surface: ID,
                    texture: h,
                },
            },
            Command::Destroy(Kind::Texture, Handle::new(h.index, h.generation)),
        ],
        bytes: vec![],
    };
    d.submit(SubmissionId(2), &frame);
    let replies = output(&mut d);
    assert!(
        replies
            .iter()
            .any(|r| r.submission.0 == 2 && matches!(r.body, ReplyBody::Refused(_))),
        "oversized present must be refused: {replies:?}"
    );

    // 3. Combined 0.75x scaled + ROTATE_90 present (6x12 logical -> 16x8 rotated swapchain buffer).
    let logical_rot = Size {
        width: 8,
        height: 16,
    };
    let scaled_rot = Size {
        width: 6,
        height: 12,
    };
    boundary(&d, |b| b.turn(Turn::ROTATE_90, extent(full)));
    d.resize_window(ID, logical_rot).unwrap();
    let src_rot = quadrants(scaled_rot);
    let r = upload_and_present(&mut d, 3, 3, scaled_rot, &src_rot);
    let (actual_size, bytes) = surface_readback(&r, 3);
    assert_eq!(actual_size, full);
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * full.width as usize + x) * 4;
        [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
    };
    // The scaled image turns clockwise. Its top left lands at the buffer's top right.
    assert_eq!(px(0, 0), BLUE, "buffer TL from logical BL");
    assert_eq!(px(15, 0), RED, "buffer TR from logical TL");
    assert_eq!(px(15, 7), GREEN, "buffer BR from logical TR");
    assert_eq!(px(0, 7), YELLOW, "buffer BL from logical BR");

    d.detach_surface(ID).unwrap();
    clean(d);
}
