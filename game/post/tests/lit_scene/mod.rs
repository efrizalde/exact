use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
use exact_game_post::{Grade, Post, ViewPost};
use exact_game_render_core::{Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, SampleCount, TextureDesc, TextureUsage,
};

struct Scene<const EFFECT: bool>;
impl<const EFFECT: bool> Game for Scene<EFFECT> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_mesh::list())
            .list(exact_game_post::grade_list())
    }
    fn setup(w: &mut World, _: &()) {
        for (x, z) in [(0.0, 0.0), (-0.5, -1.0), (0.5, 1.0)] {
            w.spawn(Transform(Pose {
                translation: Vec3::new(x, 0.0, z),
                ..Pose::IDENTITY
            }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Transform>(w, |_, at, out| {
            if at.0.translation.z == 0.0 {
                out.look(Mesh {
                    model: ModelId(0),
                    tint: [255; 4],
                });
            } else {
                out.look(Sprite::cell(0, Vec2::splat(0.5)));
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(2.0)));
        if EFFECT {
            v.post(Grade::default());
        }
    }
}
pub fn frame() -> (Frame, exact_game_render_core::LookReport) {
    options::<true>(true)
}
pub fn options<const EFFECT: bool>(lit: bool) -> (Frame, exact_game_render_core::LookReport) {
    let (sim, view, mut renderer) = prepare::<EFFECT>(lit);
    let report = renderer.report(&sim, &view, 1.0);
    (draw(&sim, &view, &mut renderer, true), report)
}
pub fn prepare<const EFFECT: bool>(lit: bool) -> (Sim, View, Renderer) {
    prepare_at::<EFFECT>(lit, None)
}
pub fn prepare_at<const EFFECT: bool>(lit: bool, percent: Option<u8>) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Scene<EFFECT>>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    );
    if lit {
        view = view.lit();
    }
    let mut mesh = Meshes::new().linear();
    mesh.model(Model {
        vertices: [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| Vertex {
                position: Vec3::new(x, y, 0.0),
                colour: [128, 64, 32, 255],
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        parts: vec![Part {
            indices: 0..6,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    });
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(mesh);
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[17, 81, 153, 255]])));
    if let Some(percent) = percent {
        renderer.add(exact_game_post::post!(lit; builtins).scaled(percent));
    } else {
        renderer.add(Post::builtins().lit());
    }
    renderer.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
    (sim, view, renderer)
}
pub fn draw(sim: &Sim, view: &View, renderer: &mut Renderer, create: bool) -> Frame {
    let mut frame = renderer.frame(
        sim,
        view,
        1.0,
        PresentTarget::SharedTexture(Handle::new(0, 1)),
    );
    if create {
        let [width, height] = view.size_pixels();
        frame.commands.insert(
            0,
            Command::CreateTexture(
                Handle::new(0, 1),
                TextureDesc {
                    size: exact_gpu_device::Size { width, height },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT
                        | TextureUsage::COPY_SRC
                        | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
        );
    }
    frame.commands.push(Command::ReadTexture {
        texture: Handle::new(0, 1),
        into: 1,
    });
    frame
}

pub mod scaled;
