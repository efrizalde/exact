use exact_game_core::*;
use exact_game_post::{
    Bloom, Effect, EffectStep, EffectSteps, Grade, ParameterKind, Parameters, Post, SnippetField,
    ToneCurve, ToneMap, ViewPost,
};
use exact_game_render_core::{Blend, Renderer};
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, SampleCount, TextureDesc, TextureUsage,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Data)]
struct Patch {
    offset: f32,
    radiance: f32,
}
impl Effect for Patch {
    const NAME: &'static str = "radiance";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
        let d = abs(point - vec2f(0.5));
        let delta = abs(point * size - floor(size*0.5) - vec2f(0.5+p[0].x,0.5));
        let coverage = max(0.0,1.0-delta.x)*max(0.0,1.0-delta.y);
        let mask = select(select(0.0,1.0,max(d.x,d.y)<0.125),coverage,p[0].x>=0.0);
        return vec4f(vec3f(p[1].x*select(mask, 1.0, p[0].x == -2.0)),1.0);
    }"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "offset",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "radiance",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, p: &mut Parameters) {
        p.f32(self.offset);
        p.f32(self.radiance);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Quarter;

impl Effect for Quarter {
    const NAME: &'static str = "quarter";
    const WGSL: &'static str = Bloom::WGSL;
    const STEPS: Option<&'static EffectSteps> = Some(&EffectSteps {
        vertex: "bloom_vertex",
        single: "bloom_single",
        steps: &[
            EffectStep {
                fragment: "bloom_extract",
                reads: [&["post.scene"], &["post.a"], &["post.b"]],
                target: Some(("quarter", 2)),
                level: 2,
                filtered: false,
                blend: Blend::Opaque,
            },
            EffectStep {
                fragment: "bloom_compose",
                reads: [
                    &["post.scene", "quarter"],
                    &["post.a", "quarter"],
                    &["post.b", "quarter"],
                ],
                target: None,
                level: 2,
                filtered: true,
                blend: Blend::Opaque,
            },
        ],
    });
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Data)]
struct Case {
    radiance: f32,
    order: u32,
    offset: f32,
}
components! { resources: [Case], looks: [Patch, Quarter], }
struct Scene;
impl Game for Scene {
    type Args = Case;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::bloom_list())
            .list(exact_game_post::tone_map_list())
    }
    fn setup(w: &mut World, case: &Case) {
        w.insert_resource(*case);
    }
    fn tick(_: &mut World, _: &Input, _: &Case) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(read: &Read, v: &mut ViewTick) {
        let case = read.resource::<Case>();
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(2.0)));
        v.post(Patch {
            offset: case.offset,
            radiance: case.radiance,
        });
        let bloom = Bloom {
            threshold: 1.,
            intensity: 1.,
            radius: 4.,
        };
        let tone = ToneMap {
            curve: ToneCurve::Reinhard,
        };
        if case.order == 9 {
            v.post(Grade {
                exposure: -15.,
                saturation: 1.09,
                ..Grade::default()
            });
            v.post(bloom);
            v.post(tone);
            return;
        }
        if case.order == 3 {
            v.post(tone);
        }
        if matches!(case.order, 6 | 7) {
            v.post(Quarter);
        } else if (1..=5).contains(&case.order)
            && !(case.order == 5 && v.size_points().width == 32.)
        {
            v.post(bloom);
        }
        if matches!(case.order, 2 | 7 | 8) {
            v.post(tone);
        }
        if case.order == 4 {
            v.post(bloom);
        }
        if case.offset >= 0. {
            v.post(Grade {
                exposure: -4.,
                ..Grade::default()
            });
        }
    }
}
pub fn frame(size: [u32; 2], radiance: f32, order: u32) -> Frame {
    image(size, radiance, order, -1.)
}
pub fn image(size: [u32; 2], radiance: f32, order: u32, offset: f32) -> Frame {
    let (sim, view, mut renderer) = prepare(size, radiance, order, offset, true);
    readback(size, &sim, &view, &mut renderer)
}
pub fn prepare(
    size: [u32; 2],
    radiance: f32,
    order: u32,
    offset: f32,
    register: bool,
) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Scene>(
        Case {
            radiance,
            order,
            offset,
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: size[0] as f32,
            height: size[1] as f32,
        },
        1.,
    )
    .lit();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    let mut post = Post::new().effect::<Patch>().effect::<Grade>().lit();
    if matches!(order, 6 | 7) {
        post = post.effect::<Quarter>();
    } else if register {
        post = post.effect::<Bloom>();
    }
    renderer.add(post);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    (sim, view, renderer)
}
pub fn readback(size: [u32; 2], sim: &Sim, view: &View, renderer: &mut Renderer) -> Frame {
    let target = Handle::new(0, 1);
    let mut frame = renderer.frame(sim, view, 1., PresentTarget::SharedTexture(target));
    frame.commands.insert(
        0,
        Command::CreateTexture(
            target,
            TextureDesc {
                size: exact_gpu_device::Size {
                    width: size[0],
                    height: size[1],
                },
                format: exact_game_render_core::TARGET_FORMAT,
                usage: TextureUsage::RENDER_ATTACHMENT
                    | TextureUsage::COPY_SRC
                    | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
    );
    frame.commands.push(Command::ReadTexture {
        texture: target,
        into: 1,
    });
    frame
}

pub const CASES: [(f32, u32); 9] = [
    (4., 1),
    (0.5, 0),
    (0.5, 1),
    (1., 0),
    (1., 1),
    (4., 2),
    (4., 3),
    (4., 4),
    (4., 0),
];

#[cfg(test)]
pub fn change(sim: &mut Sim, radiance: f32, order: u32) {
    sim.edit(|w| {
        let mut case = w.resource_mut::<Case>();
        case.radiance = radiance;
        case.order = order;
    });
}
