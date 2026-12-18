use exact_game_render_core::{LINEAR_FORMAT, TARGET_FORMAT};
use exact_gpu_device::{Command, Frame, Handle, SampleCount, TextureDesc, TextureUsage};

pub const SIDE: u32 = 16;
pub fn read_target(frame: &mut Frame, target: Handle<exact_gpu_device::Texture>) {
    let desc = TextureDesc {
        size: exact_gpu_device::Size {
            width: SIDE,
            height: SIDE,
        },
        format: TARGET_FORMAT,
        usage: TextureUsage::RENDER_ATTACHMENT
            | TextureUsage::COPY_SRC
            | TextureUsage::TEXTURE_BINDING,
        samples: SampleCount::One,
        layers: 0,
    };
    frame
        .commands
        .insert(0, Command::CreateTexture(target, desc));
    frame.commands.push(Command::ReadTexture {
        texture: target,
        into: 1,
    });
}

pub fn read_scene(frame: &mut Frame, target: Handle<exact_gpu_device::Texture>) {
    read_target(frame, target);
    let mut scene = None;
    for command in &mut frame.commands {
        if let Command::CreateTexture(handle, desc) = command {
            if desc.format == LINEAR_FORMAT {
                desc.usage = desc.usage | TextureUsage::COPY_SRC;
                scene = Some(*handle);
            }
        }
    }
    let scene = scene.expect("a lit view's frame makes its float scene");
    frame.commands.push(Command::ReadTexture {
        texture: scene,
        into: 2,
    });
}
