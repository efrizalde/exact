//! DirectComposition arms for the Win32 tally (LLP 1197 D4).
use super::{retained, Frame, Quad, TextLayer};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct2D::Common::D2D_RECT_F,
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            DirectComposition::*,
            Dxgi::{Common::*, *},
        },
    },
};

pub(super) fn presenter(
    handle: usize,
    premultiplied: bool,
) -> impl FnMut(&Frame, &[Quad], (u32, u32), &TextLayer) -> std::result::Result<(), String> {
    let mut slot = None;
    move |frame, batch, pixels, text| {
        let (pitch, area) = if batch.is_empty() && text.is_empty() {
            let pitch = retained::pitch(frame.width, frame.height, frame.pixels.len())?;
            (
                pitch,
                retained::content(frame.width, frame.height, &frame.pixels),
            )
        } else {
            if frame.width == 0 || frame.height == 0 || !frame.pixels.is_empty() {
                return Err("supply dimensions alone with a hardware fill batch".into());
            }
            (0, (0, 0, frame.width, frame.height))
        };
        retained::submit(
            &mut slot,
            || Surface::open(handle, (area.2, area.3), premultiplied),
            |surface| surface.present(frame, pitch, area, batch, pixels, text),
            |error| {
                matches!(
                    error.code(),
                    DXGI_ERROR_DEVICE_REMOVED
                        | DXGI_ERROR_DEVICE_RESET
                        | windows::Win32::Foundation::D2DERR_RECREATE_TARGET
                )
            },
        )
        .map_err(|error| format!("present the composition surface: {error}"))
    }
}

struct Surface {
    _target: IDCompositionTarget,
    composition: IDCompositionDevice,
    visual: IDCompositionVisual,
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain2,
    capacity: (u32, u32),
    area: (u32, u32, u32, u32),
    client: ((u32, u32), (u32, u32)),
    scale: IDCompositionScaleTransform,
    stretch: IDCompositionScaleTransform,
    #[cfg(feature = "quads")]
    pipeline: Option<super::quads::Pipeline>,
    #[cfg(all(feature = "directwrite", feature = "quads"))]
    text: Option<crate::DeviceText>,
}

impl Surface {
    fn open(handle: usize, size: (u32, u32), premultiplied: bool) -> Result<Self> {
        let hwnd = HWND(handle as _);
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                if cfg!(feature = "quads") {
                    D3D_DRIVER_TYPE_HARDWARE
                } else {
                    D3D_DRIVER_TYPE_WARP
                },
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let context = context
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let dxgi: IDXGIDevice1 = device.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                Scaling: DXGI_SCALING_STRETCH,
                // Both painters write fully opaque pixels. The alpha declaration
                // affects frame pacing even when it leaves every color unchanged.
                AlphaMode: if premultiplied {
                    DXGI_ALPHA_MODE_PREMULTIPLIED
                } else {
                    DXGI_ALPHA_MODE_IGNORE
                },
                ..Default::default()
            };
            let chain: IDXGISwapChain2 = factory
                .CreateSwapChainForComposition(&device, &desc, None)?
                .cast()?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let root = composition.CreateVisual()?;
            // Apply the same physical transform to the crop and its backdrop.
            let scale = composition.CreateScaleTransform()?;
            root.SetTransform(&scale)?;
            root.SetBitmapInterpolationMode(
                DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            )?;
            let pixel = composition.CreateVisual()?;
            pixel.SetContent(&chain)?;
            pixel.SetBitmapInterpolationMode(
                DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            )?;
            pixel.SetClip2(&D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: 1.0,
                bottom: 1.0,
            })?;
            let stretch = composition.CreateScaleTransform()?;
            let ground = composition.CreateVisual()?;
            ground.AddVisual(&pixel, false, None)?;
            ground.SetTransform(&stretch)?;
            root.AddVisual(&ground, false, None)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            root.AddVisual(&visual, true, &ground)?;
            target.SetRoot(&root)?;
            Ok(Self {
                _target: target,
                composition,
                visual,
                context,
                chain,
                capacity: size,
                area: (0, 0, 0, 0),
                client: ((0, 0), (0, 0)),
                scale,
                stretch,
                #[cfg(feature = "quads")]
                pipeline: None,
                #[cfg(all(feature = "directwrite", feature = "quads"))]
                text: None,
            })
        }
    }

    fn present(
        &mut self,
        frame: &Frame,
        pitch: u32,
        area: (u32, u32, u32, u32),
        batch: &[Quad],
        pixels: (u32, u32),
        text: &TextLayer,
    ) -> Result<()> {
        let (x, y, width, height) = area;
        let size = (width, height);
        let client = ((frame.width, frame.height), pixels);
        unsafe {
            let changed = self.client != client || self.area != area;
            if self.client != client {
                self.stretch.SetScaleX2(frame.width as f32)?;
                self.stretch.SetScaleY2(frame.height as f32)?;
                self.scale
                    .SetScaleX2(pixels.0 as f32 / frame.width as f32)?;
                self.scale
                    .SetScaleY2(pixels.1 as f32 / frame.height as f32)?;
                self.client = client;
            }
            if self.area != area {
                self.visual.SetOffsetX2(x as f32)?;
                self.visual.SetOffsetY2(y as f32)?;
                if !retained::fits(self.capacity, size) {
                    self.chain.ResizeBuffers(
                        0,
                        size.0,
                        size.1,
                        DXGI_FORMAT_UNKNOWN,
                        DXGI_SWAP_CHAIN_FLAG(0),
                    )?;
                    self.capacity = size;
                }
                // A source-size change scales the content on this presenter.
                // Clip the visual to the initialized part of the buffer.
                self.visual.SetClip2(&D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: width as f32,
                    bottom: height as f32,
                })?;
                self.area = area;
            }
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            if !text.is_empty() {
                #[cfg(all(feature = "directwrite", feature = "quads"))]
                {
                    if self.text.is_none() {
                        self.text = Some(crate::DeviceText::new(&self.context.GetDevice()?)?);
                    }
                    self.text.as_ref().unwrap().draw(&back, batch, text)?;
                }
                #[cfg(not(all(feature = "directwrite", feature = "quads")))]
                unreachable!("only a DirectWrite hardware frame carries layouts");
            } else if batch.is_empty() {
                let start = y as usize * frame.width as usize + x as usize;
                let source = &frame.pixels[start..];
                // The checked pitch spans one row. The painter stores opaque
                // 0xFFRRGGBB words, already BGRA in memory on Windows.
                let region = D3D11_BOX {
                    right: width,
                    bottom: height,
                    back: 1,
                    ..Default::default()
                };
                let region = (size != self.capacity).then_some(&region as *const _);
                self.context
                    .UpdateSubresource(&back, 0, region, source.as_ptr().cast(), pitch, 0);
            } else {
                #[cfg(feature = "quads")]
                super::quads::draw(&mut self.pipeline, &self.context, &back, size, batch)?;
                #[cfg(not(feature = "quads"))]
                unreachable!("only the hardware presenter accepts quads");
            }
            self.chain.Present(0, DXGI_PRESENT(0)).ok()?;
            if changed {
                self.composition.Commit()?;
            }
            Ok(())
        }
    }
}
