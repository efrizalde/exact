//! Opaque, pixel-aligned fills and bitmap cells in one instanced strip per frame (LLP 1197 D4).
use super::Quad;
use display::{font, Rect};
use std::mem::{offset_of, size_of};
use windows::{
    core::{s, Error, Result},
    Win32::{
        Foundation::E_POINTER,
        Graphics::{
            Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, Direct3D11::*, Dxgi::Common::*,
        },
    },
};

#[repr(C)]
struct Instance {
    bounds: [i32; 4],
    clip: [i32; 4],
    radius: i32,
    rgba: u32,
}

const SCALE_BYTES: u32 = size_of::<[f32; 2]>() as u32;
const STRIDE: u32 = size_of::<Instance>() as u32;

fn rect_xywh(rect: Rect) -> [i32; 4] {
    [rect.x, rect.y, rect.w, rect.h]
}

fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| Error::from(E_POINTER))
}

// Cross-builds from other hosts have no Windows shader compiler.
#[cfg(not(exact_baked_quads))]
#[path = "compiler.rs"]
mod compiler;

pub(super) struct Pipeline {
    layout: ID3D11InputLayout,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    buffers: [Option<ID3D11Buffer>; 2],
    strike: Option<ID3D11ShaderResourceView>,
    capacity: usize,
}

impl Pipeline {
    fn create(device: &ID3D11Device) -> Result<Self> {
        #[cfg(exact_baked_quads)]
        let (vertex, pixel) = (
            include_bytes!(concat!(env!("OUT_DIR"), "/vertex.dxbc")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/pixel.dxbc")).as_slice(),
        );
        #[cfg(not(exact_baked_quads))]
        let (vertex, pixel) = compiler::programs()?;
        let field = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: offset as u32,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
            ..Default::default()
        };
        // Both slots read one buffer. Slot 1 keeps reading its scale prefix.
        let mut scale = field(s!("SCALE"), DXGI_FORMAT_R32G32_FLOAT, 0);
        scale.InputSlot = 1;
        scale.InstanceDataStepRate = 0;
        let fields = [
            field(
                s!("BOUNDS"),
                DXGI_FORMAT_R32G32B32A32_SINT,
                offset_of!(Instance, bounds),
            ),
            field(
                s!("LIMITS"),
                DXGI_FORMAT_R32G32B32A32_SINT,
                offset_of!(Instance, clip),
            ),
            field(
                s!("RADIUS"),
                DXGI_FORMAT_R32_SINT,
                offset_of!(Instance, radius),
            ),
            field(s!("RGBA"), DXGI_FORMAT_R32_UINT, offset_of!(Instance, rgba)),
            scale,
        ];
        let (mut layout, mut vs, mut ps) = (None, None, None);
        unsafe {
            device.CreateInputLayout(&fields, vertex.as_ref(), Some(&mut layout))?;
            device.CreateVertexShader(vertex.as_ref(), None, Some(&mut vs))?;
            device.CreatePixelShader(pixel.as_ref(), None, Some(&mut ps))?;
        }
        Ok(Self {
            layout: required(layout)?,
            vs: required(vs)?,
            ps: required(ps)?,
            buffers: [None, None],
            strike: None,
            capacity: 0,
        })
    }
}

// Each texel holds one 16-bit row. Strip the CPU-only advance from each glyph.
fn strike(device: &ID3D11Device) -> Result<ID3D11ShaderResourceView> {
    let rows: Vec<_> = font::GLYPHS.iter().map(|(_, bitmap)| *bitmap).collect();
    let desc = D3D11_TEXTURE2D_DESC {
        Width: font::LINE,
        Height: rows.len() as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R16_UINT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: rows.as_ptr().cast(),
        SysMemPitch: font::LINE * size_of::<u16>() as u32,
        ..Default::default()
    };
    let (mut texture, mut view) = (None, None);
    unsafe {
        device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
        device.CreateShaderResourceView(&required(texture)?, None, Some(&mut view))?;
    }
    required(view)
}

pub(super) fn draw(
    slot: &mut Option<Pipeline>,
    context: &ID3D11DeviceContext,
    back: &ID3D11Texture2D,
    size: (u32, u32),
    batch: &[Quad],
) -> Result<()> {
    let device = unsafe { context.GetDevice()? };
    let pipeline = match slot {
        Some(p) => p,
        None => slot.insert(Pipeline::create(&device)?),
    };
    let width = size.0 as f32;
    let height = size.1 as f32;
    let scale = [2.0 / width, -2.0 / height];
    unsafe {
        if pipeline.capacity < batch.len() {
            let capacity = batch
                .len()
                .next_power_of_two()
                .min(batch.len().next_multiple_of(64));
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: capacity as u32 * STRIDE + SCALE_BYTES,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut buffer = None;
            device.CreateBuffer(&desc, None, Some(&mut buffer))?;
            let buffer = required(buffer)?;
            pipeline.buffers = [Some(buffer.clone()), Some(buffer)];
            pipeline.capacity = capacity;
        }
        let buffer = required(pipeline.buffers[0].as_ref())?;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        // The painter caps the count at 65536. The mapped range holds at
        // least that frame's count and is write-only until Unmap.
        mapped.pData.cast::<[f32; 2]>().write_unaligned(scale);
        let instances = mapped
            .pData
            .byte_add(SCALE_BYTES as usize)
            .cast::<Instance>();
        let mut text = false;
        for (i, q) in batch.iter().enumerate() {
            text |= q.glyph.is_some();
            // A negative radius carries the complemented strike index.
            let radius = q.glyph.map_or(i32::from(q.radius), |n| !i32::from(n));
            instances.add(i).write_unaligned(Instance {
                bounds: rect_xywh(q.rect),
                clip: rect_xywh(q.clip),
                radius,
                rgba: q.rgba,
            });
        }
        context.Unmap(buffer, 0);
        if text {
            if pipeline.strike.is_none() {
                pipeline.strike = Some(strike(&device)?);
            }
            context.PSSetShaderResources(0, Some(std::slice::from_ref(&pipeline.strike)));
        }
        let mut target = None;
        device.CreateRenderTargetView(back, None, Some(&mut target))?;
        context.ClearRenderTargetView(required(target.as_ref())?, &[1.0; 4]);
        context.OMSetRenderTargets(Some(&[target]), None);
        context.RSSetViewports(Some(&[D3D11_VIEWPORT {
            Width: width,
            Height: height,
            MaxDepth: 1.0,
            ..Default::default()
        }]));
        context.IASetInputLayout(&pipeline.layout);
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        context.IASetVertexBuffers(
            0,
            2,
            Some(pipeline.buffers.as_ptr()),
            Some([STRIDE, 0].as_ptr()),
            Some([SCALE_BYTES, 0].as_ptr()),
        );
        context.VSSetShader(&pipeline.vs, None);
        context.PSSetShader(&pipeline.ps, None);
        context.DrawInstanced(4, batch.len() as u32, 0, 0);
        // ResizeBuffers needs every back-buffer reference released.
        context.OMSetRenderTargets(None, None);
    }
    Ok(())
}
