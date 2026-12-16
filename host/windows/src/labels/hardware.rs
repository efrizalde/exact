//! Keep one Direct2D context per presenter. The swap chain owns the target.
use super::*;
use crate::TextLayer;
use windows::{
    core::Interface,
    Win32::{
        Foundation::E_INVALIDARG,
        Graphics::{
            Direct3D11::{ID3D11Device, ID3D11Texture2D},
            Dxgi::{IDXGIDevice, IDXGISurface},
        },
    },
};

pub struct DeviceText {
    target: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
}

fn bounds(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x as f32,
        top: r.y as f32,
        right: (r.x + r.w) as f32,
        bottom: (r.y + r.h) as f32,
    }
}

fn color(rgba: u32) -> D2D1_COLOR_F {
    let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
    D2D1_COLOR_F { r, g, b, a }
}

impl DeviceText {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&device.cast::<IDXGIDevice>()?)?;
            let target = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Self { target, brush })
        }
    }

    pub fn draw(&self, back: &ID3D11Texture2D, quads: &[Quad], text: &TextLayer) -> Result<()> {
        let labels = text.labels.as_deref().ok_or(E_INVALIDARG)?;
        if labels.last().is_some_and(|ink| ink.at > quads.len())
            || quads.iter().any(|q| q.glyph.is_some())
        {
            return Err(E_INVALIDARG.into());
        }
        let target = &self.target;
        unsafe {
            let image = target.CreateBitmapFromDxgiSurface(
                &back.cast::<IDXGISurface>()?,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                }),
            )?;
            target.SetTarget(&image);
            target.BeginDraw();
            target.Clear(Some(&color(display::paint::GROUND)));
            let mut start = 0;
            for ink in labels {
                self.fills(&quads[start..ink.at]);
                target.PushAxisAlignedClip(&bounds(ink.bounds), D2D1_ANTIALIAS_MODE_ALIASED);
                ink.draw(target, &self.brush, 0, 0);
                target.PopAxisAlignedClip();
                target.SetTransform(&Matrix3x2::identity());
                start = ink.at;
            }
            self.fills(&quads[start..]);
            let result = target.EndDraw(None, None);
            // ResizeBuffers needs all references to the old buffer released.
            target.SetTarget(None);
            result
        }
    }

    fn fills(&self, quads: &[Quad]) {
        for q in quads {
            let radius = f32::from(q.radius);
            unsafe {
                self.brush.SetColor(&color(q.rgba));
                self.target
                    .PushAxisAlignedClip(&bounds(q.clip), D2D1_ANTIALIAS_MODE_ALIASED);
                self.target.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: bounds(q.rect),
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &self.brush,
                );
                self.target.PopAxisAlignedClip();
            }
        }
    }
}
