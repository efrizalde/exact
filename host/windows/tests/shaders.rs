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
fn seeded_bitmap_labels_match_warp_readback() {
    compare(D3D_DRIVER_TYPE_WARP);
}

#[test]
#[ignore = "requires a hardware D3D11 adapter"]
fn seeded_bitmap_labels_match_hardware_readback() {
    compare(D3D_DRIVER_TYPE_HARDWARE);
}

fn compare(driver: D3D_DRIVER_TYPE) {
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
    let mut pipeline = None;
    labels::frames(|expected, commands| {
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: expected.width,
            Height: expected.height,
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
        quads::draw(
            &mut pipeline,
            &context,
            &back,
            (desc.Width, desc.Height),
            commands,
        )
        .unwrap();
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let staging = texture(&desc);
        let mut pixels = Vec::with_capacity(expected.pixels.len());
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
        println!("{} commands for {} pixels", commands.len(), pixels.len());
        assert_eq!(pixels.len(), expected.pixels.len());
        for (i, (pixel, reference)) in pixels.iter().zip(&expected.pixels).enumerate() {
            assert_eq!(pixel, reference, "pixel {i}");
        }
    });
}
