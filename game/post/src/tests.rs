use super::*;

#[cfg(debug_assertions)]
#[test]
fn seeded_leaked_registration_name_is_refused() {
    let accept = |source: &str| {
        let compact: String = source.split_whitespace().collect();
        assert!(
            !compact.contains("Box::leak("),
            "retain or borrow registration names"
        );
    };
    let source = include_str!("lib.rs").split("#[cfg(test)]").next().unwrap();
    accept(source);
    let seeded = source.replace(
        "name: E::NAME,",
        "name: Box::leak(E::NAME.to_owned().into_boxed_str()),",
    );
    assert_ne!(source, seeded);
    assert!(std::panic::catch_unwind(|| accept(&seeded)).is_err());
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Broken;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct WrongSignature;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct WrongFields {
    amount: f32,
}
components! { looks: [Broken, WrongSignature, WrongFields], }
impl Effect for Broken {
    const NAME: &'static str = "broken-lines";
    const WGSL: &'static str = "fn effect( -> vec4f {";
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}
impl Effect for WrongSignature {
    const NAME: &'static str = "wrong-signature";
    const WGSL: &'static str = "fn effect() -> vec4f { return vec4f(1.0); }";
    const FIELDS: &'static [SnippetField] = &[];
    fn parameters(&self, _: &mut Parameters) {}
}
impl Effect for WrongFields {
    const NAME: &'static str = "wrong-fields";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f { return colour; }"#;
    const FIELDS: &'static [SnippetField] = &[SnippetField {
        name: "other",
        blend: ParameterKind::Step,
    }];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.amount);
    }
}

#[test]
fn tone_curves_map_three_stated_inputs() {
    for (input, none, reinhard, filmic) in [
        (0.0, 0.0, 0.0, 0.0),
        (0.5, 0.5, 1.0 / 3.0, 0.6163069),
        (1.0, 1.0, 0.5, 0.8037974),
    ] {
        assert_eq!(ToneCurve::None.map(input), none);
        assert!((ToneCurve::Reinhard.map(input) - reinhard).abs() < 0.000001);
        assert!((ToneCurve::Filmic.map(input) - filmic).abs() < 0.000001);
    }
}

#[test]
fn parameters_keep_both_ticks_and_step_classification() {
    let old = ToneMap {
        curve: ToneCurve::None,
    };
    let new = ToneMap {
        curve: ToneCurve::Filmic,
    };
    let snippet = ShaderSnippet::new::<ToneMap>(ToneMap::NAME, ToneMap::WGSL, ToneMap::FIELDS);
    let bytes = encoded(&snippet, &old, &new);
    assert_eq!(bytes.len(), PAYLOAD_BYTES);
    assert_eq!(&bytes[0..4], &0.0f32.to_le_bytes());
    assert_eq!(&bytes[SLOTS * 16..SLOTS * 16 + 4], &2.0f32.to_le_bytes());
    assert_eq!(
        u32::from_le_bytes(bytes[SLOTS * 32..SLOTS * 32 + 4].try_into().unwrap()),
        1
    );
}

#[test]
fn seeded_bad_effect_names_itself_and_its_line() {
    let panic = match std::panic::catch_unwind(|| Post::new().effect::<Broken>()) {
        Ok(_) => panic!("the broken effect was accepted"),
        Err(panic) => panic,
    };
    let text = panic.downcast_ref::<String>().unwrap();
    assert!(
        text.contains("broken-lines") && text.contains("wgsl:1:"),
        "{text}"
    );
}

#[test]
fn seeded_effect_signature_is_refused_at_registration() {
    let panic = match std::panic::catch_unwind(|| Post::new().effect::<WrongSignature>()) {
        Ok(_) => panic!("an incompatible effect signature was accepted"),
        Err(panic) => panic,
    };
    let text = panic.downcast_ref::<String>().unwrap();
    assert!(
        text.contains("wrong-signature") && text.contains("signature"),
        "{text}"
    );
}

#[test]
fn seeded_field_list_must_match_data_shape_and_drive_blending() {
    let panic = match std::panic::catch_unwind(|| Post::new().effect::<WrongFields>()) {
        Ok(_) => panic!("a conflicting field declaration was accepted"),
        Err(panic) => panic,
    };
    let text = panic.downcast_ref::<String>().unwrap();
    assert!(
        text.contains("wrong-fields") && text.contains("amount"),
        "{text}"
    );
}

#[test]
fn forgetting_a_view_leaves_no_zombie_view_state() {
    use exact_game_core::{
        Camera, Game, Identity, Input, Lens, Registration, Settings, Sim, Size, View, ViewId, World,
    };
    use exact_game_render_core::Renderer;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct SharedPost(Rc<RefCell<Post>>);
    impl Producer for SharedPost {
        fn register(&mut self, r: &mut Registrar<'_>) {
            self.0.borrow_mut().register(r);
        }
        fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
            self.0.borrow_mut().sync(changes, out);
        }
        fn schedule(
            &mut self,
            view: ViewId,
            pixels: [u32; 2],
            reversed: bool,
            skipped: bool,
            has_hud: bool,
        ) -> Option<Vec<ScheduledPass>> {
            self.0
                .borrow_mut()
                .schedule(view, pixels, reversed, skipped, has_hud)
        }
        fn view_moving(&self, view: ViewId) -> bool {
            self.0.borrow().view_moving(view)
        }
        fn forget_view(&mut self, view: ViewId) {
            self.0.borrow_mut().forget_view(view);
        }
        fn draw(&self, role: Role, pass: &mut Pass<'_>) {
            self.0.borrow().draw(role, pass);
        }
        fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
            self.0.borrow().report(view, out);
        }
    }

    struct TwoViews;
    impl Game for TwoViews {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn view(_: &exact_game_core::Read, v: &mut ViewTick) {
            v.camera(Camera::new(
                exact_game_core::math::Pose::IDENTITY,
                Lens::orthographic(2.0),
            ));
            if v.anchor("effected").is_some() {
                v.post(Vignette {
                    strength: 0.5,
                    ..Vignette::default()
                });
            }
        }
    }

    let mut sim = Sim::new::<TwoViews>((), 1, Identity::default()).unwrap();
    let post = Rc::new(RefCell::new(Post::builtins()));
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.add(SharedPost(post.clone()));
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    let mut effected = View::new(ViewId(0), size, 1.0).with_anchor("effected", Default::default());
    let mut plain = View::new(ViewId(1), size, 1.0);
    renderer.advance(
        &mut sim,
        &mut [&mut effected, &mut plain],
        2,
        &Settings::default(),
    );
    assert_eq!(post.borrow().views.len(), 2);
    renderer.forget(ViewId(0));
    assert_eq!(post.borrow().views.len(), 1);
    assert!(post.borrow().views.contains_key(ViewId(1).0));
    renderer.forget(ViewId(1));
    assert!(
        post.borrow().views.is_empty(),
        "zombie ViewState remained: {}",
        post.borrow().views.len()
    );
}

#[test]
fn seeded_scene_coverage_leaves_other_clears_opaque() {
    let alpha = |linear: bool, coverage: bool| {
        let layout = (1, [96, 54], false, false, true);
        let passes = post_schedule::<true>(layout, false, linear, true, coverage);
        let scene = passes.iter().find(|p| p.name == "post.scene").unwrap();
        scene.clear_color.unwrap()[3]
    };
    assert_eq!(alpha(true, false), 1.);
    assert_eq!(alpha(false, true), 1.);
    assert_eq!(alpha(true, true), 0.);
}
