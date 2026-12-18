//! The native tally ships its shader programs and no compiler (LLP 1197 D4).
#![cfg(all(windows, feature = "quads"))]

use exact_windows::Quad;
use windows::{
    core::Interface,
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};

#[path = "quads/labels.rs"]
mod labels;
#[path = "../src/win32/quads.rs"]
mod quads;

#[cfg(exact_baked_quads)]
#[test]
fn seeded_native_tally_embeds_both_shaders_without_runtime_compilation() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_exact-windows")).unwrap();
    let contains = |needle: &[u8]| exe.windows(needle.len()).any(|part| part == needle);
    assert!(!contains(b"D3DCompile\0"), "runtime compiler import");
    let output = std::path::Path::new(env!("OUT_DIR"));
    let vertex = std::fs::read(output.join("vertex.dxbc")).unwrap();
    let pixel = std::fs::read(output.join("pixel.dxbc")).unwrap();
    assert_ne!(vertex, pixel);
    for code in [vertex, pixel] {
        assert!(code.starts_with(b"DXBC"));
        assert!(contains(&code));
    }
}

#[test]
fn seeded_instance_buffer_bounds_the_spare_space_after_growth() {
    use display::Rect;
    let (device, context) = device(D3D_DRIVER_TYPE_WARP);
    let mut pipeline = None;
    let rect = Rect {
        x: 0,
        y: 0,
        w: 2,
        h: 2,
    };
    let fill = Quad {
        rect,
        clip: rect,
        radius: 0,
        glyph: None,
        rgba: 0xff0000ff,
    };
    for count in [257, 5015] {
        let mut batch = vec![fill; count];
        batch[count - 1].rgba = 0x229944ff;
        let pixels = readback(&device, &context, (2, 2), |back| {
            quads::draw(&mut pipeline, &context, back, (2, 2), &batch).unwrap();
        });
        assert_eq!(pixels, [0xff229944; 4]);
        let mut buffers = [None, None];
        let mut strides = [0; 2];
        let mut offsets = [0; 2];
        let mut desc = D3D11_BUFFER_DESC::default();
        unsafe {
            context.IAGetVertexBuffers(
                0,
                2,
                Some(buffers.as_mut_ptr()),
                Some(strides.as_mut_ptr()),
                Some(offsets.as_mut_ptr()),
            );
            buffers[0].as_ref().unwrap().GetDesc(&mut desc);
        }
        assert_eq!(buffers[0], buffers[1]);
        assert_eq!(strides, [40, 0]);
        assert_eq!(offsets, [8, 0]);
        let slots = count.next_multiple_of(64) as u32;
        assert_eq!(desc.ByteWidth, 8 + slots * 40);
        assert!(desc.ByteWidth < 8 + count.next_power_of_two() as u32 * 40);
    }
}

#[test]
fn seeded_labels_match_warp_readback() {
    compare(D3D_DRIVER_TYPE_WARP);
}

#[test]
#[ignore = "requires a hardware D3D11 adapter"]
fn seeded_labels_match_hardware_readback() {
    compare(D3D_DRIVER_TYPE_HARDWARE);
}

fn device(driver: D3D_DRIVER_TYPE) -> (ID3D11Device, ID3D11DeviceContext) {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .unwrap();
    }
    let device = device.unwrap();
    let context = context.unwrap();
    let dxgi: IDXGIDevice = device.cast().unwrap();
    let adapter: IDXGIAdapter1 = unsafe { dxgi.GetAdapter().unwrap().cast().unwrap() };
    let info = unsafe { adapter.GetDesc1().unwrap() };
    if driver == D3D_DRIVER_TYPE_HARDWARE {
        assert_eq!(info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0);
    }
    println!("adapter {:04x}:{:04x}", info.VendorId, info.DeviceId);
    (device, context)
}

fn compare(driver: D3D_DRIVER_TYPE) {
    let (device, context) = device(driver);
    let mut pipeline = None;
    labels::frames(|expected, commands| {
        let pixels = readback(
            &device,
            &context,
            (expected.width, expected.height),
            |back| {
                quads::draw(
                    &mut pipeline,
                    &context,
                    back,
                    (expected.width, expected.height),
                    commands,
                )
                .unwrap();
            },
        );
        println!("{} commands for {} pixels", commands.len(), pixels.len());
        assert_eq!(pixels.len(), expected.pixels.len());
        for (i, (pixel, reference)) in pixels.iter().zip(&expected.pixels).enumerate() {
            assert_eq!(pixel, reference, "pixel {i}");
        }
    });
    #[cfg(feature = "directwrite")]
    native_frames(&device, &context);
}

fn readback(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    (width, height): (u32, u32),
    draw: impl FnOnce(&ID3D11Texture2D),
) -> Vec<u32> {
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let texture = |desc: &D3D11_TEXTURE2D_DESC| {
        let mut result = None;
        unsafe {
            device
                .CreateTexture2D(desc, None, Some(&mut result))
                .unwrap()
        };
        result.unwrap()
    };
    let back = texture(&desc);
    draw(&back);
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let staging = texture(&desc);
    let mut pixels = Vec::with_capacity((width * height) as usize);
    unsafe {
        context.CopyResource(&staging, &back);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .unwrap();
        for y in 0..desc.Height {
            let row = mapped
                .pData
                .byte_add((y * mapped.RowPitch) as usize)
                .cast::<u32>();
            pixels.extend_from_slice(std::slice::from_raw_parts(row, desc.Width as usize));
        }
        context.Unmap(&staging, 0);
    }
    pixels
}

#[cfg(feature = "directwrite")]
fn native_frames(device: &ID3D11Device, context: &ID3D11DeviceContext) {
    use exact_windows::{DeviceText, Display, Input::Expose, Program};
    const STACK: &str = r##"component App:
  view:
    column(width=288, height=60, position="relative", overflow="hidden", background-color="#efeed0"):
      text("██████████████████", position="absolute", left=-3, top=-20, width=900, font-size=72, color="#ff0000")
      box(position="absolute", left=92, top=0, width=22, height=60, background-color="#0000ff")
      text("Ab", position="absolute", left=88, top=4, font-size=20, color="#00ff00")
"##;
    let renderer = DeviceText::new(device).unwrap();
    for (source, dpi, quads, labels) in [
        (include_str!("labels.contract"), 96, 2, 5),
        (include_str!("labels.contract"), 192, 2, 5),
        (
            "component App\n  view\n    text \"Café · שלום 🌍\" font-size=24",
            120,
            0,
            1,
        ),
        (STACK, 144, 2, 2),
        (include_str!("labels.contract"), 144, 10, 5),
        (include_str!("labels.contract"), 120, 8, 5),
    ] {
        let plan = contract::compile(source).unwrap();
        let program = Program::decode(&plan.encode(), "/")
            .unwrap()
            .with_directwrite();
        let size = (320 * dpi / 96, 430 * dpi / 96);
        let mut display = Display::open(&program, size, dpi, || {}).unwrap();
        let mut cpu = Display::open(&program, size, dpi, || {}).unwrap();
        cpu.dispatch(Expose, |frame, _| Ok(frame)).unwrap();
        let reference = &cpu.host.presented().unwrap().frame.pixels;
        let mut count = 0;
        display
            .composed_text(
                display.targets().capture(Expose),
                None,
                |base, batch, pixels, text| {
                    count += 1;
                    assert!(base.pixels.is_empty(), "CPU frame at {dpi}");
                    assert_eq!((batch.len(), text.len()), (quads, labels));
                    let rendered = readback(device, context, pixels, |back| {
                        renderer.draw(back, &batch, &text).unwrap()
                    });
                    assert_eq!(rendered.len(), reference.len());
                    let mut changed = 0;
                    let width = pixels.0 as usize;
                    let mut max = 0;
                    let mut worst = 0;
                    let mut error = 0u64;
                    for (i, (&a, &b)) in reference.iter().zip(&rendered).enumerate() {
                        assert_eq!(
                            b >> 24,
                            255,
                            "{dpi} DPI at ({}, {}), reference {a:08x}, readback {b:08x}",
                            i % width,
                            i / width,
                        );
                        if a != b {
                            changed += 1;
                            for (left, right) in a.to_be_bytes().into_iter().zip(b.to_be_bytes()) {
                                let delta = left.abs_diff(right);
                                if delta > max {
                                    max = delta;
                                    worst = i;
                                }
                                error += u64::from(delta);
                            }
                        }
                    }
                    println!("DPI {dpi} changed {changed}, max {max}, error {error}");
                    // GPU glyph coverage and the tiled WIC blend round differently.
                    // Keep both the worst channel and the total error bounded.
                    assert!(
                        max <= 12 && error * 100 < rendered.len() as u64,
                        "{dpi} DPI, {labels} labels, max {max} at ({}, {}), \
                         reference {:08x}, readback {:08x}, total {error} over {} pixels",
                        worst % width,
                        worst / width,
                        reference[worst],
                        rendered[worst],
                        rendered.len(),
                    );
                    Ok((base, batch))
                },
            )
            .unwrap();
        assert_eq!(count, 1);
    }
}

#[cfg(feature = "directwrite")]
#[test]
fn seeded_native_text_stays_on_the_device_until_an_unsupported_draw() {
    use exact_windows::{Display, Held, Input::*, Program};
    let plan = contract::compile(include_str!("labels.contract")).unwrap();
    let program = Program::decode(&plan.encode(), "/")
        .unwrap()
        .with_directwrite();
    let mut reference = Display::open(&program, (480, 645), 144, || {}).unwrap();
    let mut actual = Display::open(&program, (480, 645), 144, || {}).unwrap();
    for (input, on_device) in [
        (Expose, true),
        (Expose, true),
        (Stroke("Tab", Held::default(), false), false),
        (Expose, false),
    ] {
        reference.dispatch(input, |f, _| Ok(f)).unwrap();
        let expected = reference.host.presented().unwrap();
        let mut count = 0;
        actual
            .composed_text(
                actual.targets().capture(input),
                None,
                |base, quads, dest, text| {
                    count += 1;
                    assert_eq!(dest, (480, 645));
                    if on_device {
                        assert!(base.pixels.is_empty(), "uploaded a CPU frame");
                        assert_eq!(base.pixels.capacity(), 0);
                        assert_eq!(text.len(), 5);
                        assert!(quads.iter().all(|q| q.glyph.is_none()));
                        assert_eq!(quads.len(), 10);
                    } else {
                        assert!(text.is_empty() && quads.is_empty());
                        assert!(base == expected.frame);
                    }
                    Ok((base, quads))
                },
            )
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(actual.host.presented().unwrap().controls, expected.controls);
    }
}

#[cfg(feature = "directwrite")]
#[test]
#[ignore = "requires a signed-in Windows desktop and hardware D3D11"]
fn seeded_native_text_resize_releases_the_composition_buffer() {
    use exact_windows::{Display, Input::Expose, Program};
    let plan = contract::compile(include_str!("labels.contract")).unwrap();
    let program = Program::decode(&plan.encode(), "/")
        .unwrap()
        .with_directwrite();
    let mut display = Display::open(&program, (320, 430), 96, || {}).unwrap();
    let mut count = 0;
    display
        .composed_text(
            display.targets().capture(Expose),
            None,
            |base, batch, _, text| {
                count += 1;
                assert_eq!(text.len(), 5);
                std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            let (device, _) = device(D3D_DRIVER_TYPE_HARDWARE);
                            resize(&device, &batch, &text);
                        })
                        .join()
                        .unwrap();
                });
                Ok((base, batch))
            },
        )
        .unwrap();
    assert_eq!(count, 1);
}

// Draw a layout prepared on the engine thread. Holding the back buffer
// past EndDraw prevents DXGI from resizing the next frame.
#[cfg(feature = "directwrite")]
fn resize(device: &ID3D11Device, batch: &[Quad], text: &exact_windows::TextLayer) {
    unsafe {
        let dxgi: IDXGIDevice = device.cast().unwrap();
        let factory: IDXGIFactory2 = dxgi.GetAdapter().unwrap().GetParent().unwrap();
        let chain = factory
            .CreateSwapChainForComposition(
                device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: 320,
                    Height: 430,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    Scaling: DXGI_SCALING_STRETCH,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let painter = exact_windows::DeviceText::new(device).unwrap();
        for width in [480, 320] {
            painter
                .draw(&chain.GetBuffer(0).unwrap(), batch, text)
                .unwrap();
            chain
                .ResizeBuffers(0, width, 430, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
                .unwrap();
        }
    }
}
