//! A single producer splits its world and screen batches by pass name.
use exact_game_2d::{HudAnchor, HudText, Sprites};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_post::{scene_scale, scene_scale_list, Bloom, Grade, ScaledScene, ViewPost};
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Frame};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Layer([f32; 2]);
components! { looks: [Layer], }

struct Scene<const PERCENT: u8, const LIT: bool>;
impl<const PERCENT: u8, const LIT: bool> Game for Scene<PERCENT, LIT> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(scene_scale_list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::bloom_list())
            .list(exact_game_2d::hud_list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|o| {
            o.instance("world").look(Layer([0.0; 2]));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(2.0)));
        if LIT {
            v.post(Bloom {
                intensity: 0.,
                ..Bloom::default()
            });
            v.post(Grade::default());
        } else if v.anchor("full-size").is_none() {
            scene_scale(v, PERCENT);
        }
        let point = HudAnchor::TopLeft.place(v.size_points(), v.safe_area(), Vec2::ONE, Vec2::ZERO);
        // The post channel also sees ordinary keys. This one starts with u32::MAX.
        v.instance(&-1_i32).look(Layer([point.x, point.y]));
        v.instance("text").look(
            HudText::new("H", Vec2::new(9., 1.), 6., [255; 4]).clip([-1.25, 1.25, 13.5, 19.]),
        );
    }
}

#[derive(Default)]
struct Layers {
    lit: bool,
    batches: Option<[Batch; 2]>,
}
impl Producer for Layers {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("layers");
        r.passes(&[if self.lit { "post.scene" } else { "color" }, "post.hud"]);
        r.named_look::<Layer>("landscape");
        r.shader(
            r#"
@vertex fn world(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-2,-1), vec2f(6,-1), vec2f(-2,3));
    return exact_globals.view_proj * vec4f(p[i], 0, 1);
}
@fragment fn ground(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let uv = p.xy / exact_globals.viewport;
    return vec4f(select(0., 1., uv.x > 0.5), 0., select(0., 1., uv.y > 0.5), 1.);
}
@vertex fn marker(@builtin(vertex_index) i: u32, @builtin(instance_index) n: u32)
    -> @builtin(position) vec4f {
    let a = exact_record(n);
    let origin = bitcast<vec2f>(vec2u(a.word0, a.word1));
    let p = array(vec2f(0,0), vec2f(1,0), vec2f(0,1), vec2f(0,1), vec2f(1,0), vec2f(1,1));
    return exact_globals.view_proj * vec4f(origin + p[i], 0, 1);
}
@fragment fn green() -> @location(0) vec4f { return vec4f(0, 1, 0, 1); }
"#,
        );
        let layout = &[VertexFormat::Float32];
        let quad = r.geometry(layout, vec![0; 24], None);
        let pipeline = Pipeline::new(Role::Color, "world", layout).fragment("ground");
        let world = if self.lit {
            r.scene_pipeline(pipeline)
        } else {
            r.pipeline(pipeline)
        };
        let hud = r.pipeline(
            Pipeline::new(Role::Color, "marker", layout)
                .fragment("green")
                .depth_write(false),
        );
        self.batches = Some([Batch::new(world, quad).range(0, 3), Batch::new(hud, quad)]);
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, layer) in changes.of::<Layer>() {
            if let Some(layer) = layer {
                out.set(owner, 0, Draw::new(0).words(layer.0.map(f32::to_bits)));
            } else {
                out.remove(owner, 0);
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let [world, hud] = self.batches.as_ref().unwrap();
        match (pass.name(), pass.view()) {
            ("color" | "post.scene", None) => pass.draw(world.clone()),
            ("post.hud", Some(_)) => pass.draw(hud.clone()),
            _ => {}
        }
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

pub fn prepare<const PERCENT: u8>(samples: SampleCount) -> (Sim, View, Renderer) {
    prepare_world::<PERCENT, false>(samples)
}

pub fn prepare_world<const PERCENT: u8, const LIT: bool>(
    samples: SampleCount,
) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Scene<PERCENT, LIT>>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 16.,
            height: 16.,
        },
        2.,
    )
    .with_safe_area(Insets {
        left: 1.5,
        top: 2.5,
        ..Insets::default()
    });
    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 1);
    renderer.msaa(samples);
    renderer.add(Layers {
        lit: LIT,
        ..Default::default()
    });
    renderer.add(Sprites::screen_hud());
    if LIT {
        view = view.lit();
        renderer.add(exact_game_post::post!(lit; builtins, Bloom).scaled(PERCENT));
    } else {
        renderer.add(ScaledScene::default());
    }
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, renderer)
}

pub fn frame<const PERCENT: u8>(samples: SampleCount) -> Frame {
    let (sim, view, mut renderer) = prepare::<PERCENT>(samples);
    super::draw(&sim, &view, &mut renderer, true)
}

pub fn comparison() -> [Frame; 4] {
    [
        frame::<100>(SampleCount::One),
        frame::<50>(SampleCount::One),
        frame::<100>(SampleCount::Four),
        frame::<50>(SampleCount::Four),
    ]
}
