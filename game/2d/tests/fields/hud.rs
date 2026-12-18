use super::*;
use exact_game_render_core::Renderer;
use exact_gpu_device::Capabilities;

struct Inspect(ScreenHud);

impl Producer for Inspect {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.0.register(r);
        assert_eq!(
            self.0.atlas.rgba.capacity(),
            0,
            "HUD retained a second pixel buffer"
        );
        assert_eq!(self.0.atlas.size(), [64, 32]);
        assert_eq!(self.0.atlas.cells(), 8);
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.0.sync(changes, out);
    }

    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.draw(role, pass);
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.0.report(view, out);
    }
}

#[test]
fn screen_hud_releases_the_pixel_allocation_at_registration() {
    let atlas = Atlas::new([64, 32], [4, 2], vec![123; 64 * 32 * 4]);
    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 1);
    renderer.add(Inspect(Sprites::screen_hud().atlas(atlas)));
}
